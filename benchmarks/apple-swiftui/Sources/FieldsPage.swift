import SwiftUI

/// The Fields page (crates/framebind-gallery/src/fields_glass.rs over fields.rs) as a grouped
/// `Form`: the Account section (name, email and password as form rows, then Continue), the Note
/// section with the echo line above the note, and the States section (a one-time code, a
/// nickname a button disables, then a read-only field, a disabled one, one with an error and a
/// search field). A form row is the field's label at the start and the field after it. The echo,
/// the email check and Continue's rule are `FieldsModel`.
struct FieldsPage: View {
    @State private var model = FieldsModel()
    @State private var emailError: String?
    /// The password lives here, not in `FieldsModel`: the model's echo has no way to reach it.
    @State private var password = ""
    @State private var showPassword = false
    @State private var code = ""
    @State private var showCode = false
    @State private var nickname = ""
    @State private var nicknameOn = true
    /// The disabled field's text: it never changes, as no edit reaches a disabled field.
    @State private var disabledText = ""
    @State private var errorText = ""
    @State private var search = ""
    @FocusState private var focus: Focus?

    var body: some View {
        Form {
            accountSection
            noteSection
            statesSection
        }
        .formStyle(.grouped)
        // A shown secret masks again when the focus moves to another field. A nil focus is not a
        // move: the swap between `SecureField` and `TextField` passes through it. Done masks
        // through `SecretBox`.
        .onChange(of: focus) { next in
            guard let next else { return }
            if next != .password && next != .passwordEye { showPassword = false }
            if next != .code && next != .codeEye { showCode = false }
        }
    }

    private var accountSection: some View {
        Section {
            FormRow(label: FieldsModel.placeholders[0]) {
                TextField(FieldsModel.placeholders[0], text: $model.name)
                    .focused($focus, equals: .name)
                    .wordsCapitalised()
                    .submitLabel(.next)
                    .onSubmit { focus = .email }
            }
            FormRow(label: FieldsModel.placeholders[1]) {
                ErrorLabeled(message: emailError) {
                    TextField(FieldsModel.placeholders[1], text: $model.email)
                        .focused($focus, equals: .email)
                        .emailKeyboard()
                        .submitLabel(.next)
                        .onSubmit { focus = .password }
                        // The gallery gives the error as the field's description.
                        .accessibilityHint(emailError ?? "")
                }
            }
            FormRow(label: FieldsModel.placeholders[2]) {
                SecretBox(
                    text: $password, name: FieldsModel.placeholders[2],
                    shown: $showPassword, label: FieldsModel.revealLabel, focus: $focus,
                    field: .password, eye: .passwordEye, doneOnReturn: true)
            }
            let canContinue = model.canContinue(passwordFilled: !password.isEmpty)
            AppButton(title: FieldsModel.continueTitle) { continueTapped() }
                .disabled(!canContinue)
        } header: {
            header(0)
        }
    }

    /// An email without `@` gets the error and the focus; a good one clears it and gives up
    /// the focus. It reads the email only.
    private func continueTapped() {
        emailError = FieldsModel.emailError(for: model.email)
        if emailError == nil {
            focus = nil
            showPassword = false
            showCode = false
        } else {
            focus = .email
        }
    }

    private var noteSection: some View {
        Section {
            EchoLine(text: model.echoLine)
            NoteEditor(text: $model.note, placeholder: FieldsModel.placeholders[3], focus: $focus)
        } header: {
            header(1)
        }
    }

    private var statesSection: some View {
        Section {
            FormRow(label: FieldsModel.placeholders[4]) {
                // No Return handler, as the gallery's code field has none.
                SecretBox(
                    text: $code, name: FieldsModel.placeholders[4],
                    shown: $showCode, label: FieldsModel.codeRevealLabel, focus: $focus,
                    field: .code, eye: .codeEye, doneOnReturn: false)
            }
            FormRow(label: FieldsModel.placeholders[5]) {
                TextField(FieldsModel.placeholders[5], text: $nickname)
                    .focused($focus, equals: .nickname)
                    .disabled(!nicknameOn)
            }
            AppButton(title: FieldsModel.nicknameButtonTitle(enabled: nicknameOn), variant: .tonal) {
                nicknameOn.toggle()
                if !nicknameOn && focus == .nickname { focus = nil }
            }
            FormRow(label: FieldsModel.placeholders[6]) { readOnlyRow }
            FormRow(label: FieldsModel.placeholders[7]) {
                TextField(FieldsModel.placeholders[7], text: $disabledText)
                    .disabled(true)
            }
            FormRow(label: FieldsModel.placeholders[8]) {
                ErrorLabeled(message: FieldsModel.stateErrorText) {
                    TextField(FieldsModel.placeholders[8], text: $errorText)
                        .focused($focus, equals: .error)
                        .accessibilityHint(FieldsModel.stateErrorText)
                }
            }
            FormRow(label: FieldsModel.searchPlaceholder) { SearchBox(text: $search, focus: $focus) }
        } header: {
            header(2)
        }
    }

    /// The read-only field: its text, which can be selected and copied, and no edit and no
    /// keyboard. SwiftUI has no read-only `TextField`, so it is a `Text` named by the
    /// placeholder.
    private var readOnlyRow: some View {
        Text(FieldsModel.readOnlyText)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(FieldsModel.placeholders[6])
            .accessibilityValue(FieldsModel.readOnlyText)
    }

    /// A section's header: its label alone, as the gallery's Glass groups have (the hints in
    /// `FieldsModel.sections` are the Soft page's), without the system's upper-casing.
    private func header(_ index: Int) -> some View {
        Text(FieldsModel.sections[index].0).textCase(nil)
    }
}

/// A form row: `label` at the start and the field after it. The field keeps its own title, the
/// placeholder and its accessibility name, so on iOS the row's label is hidden from
/// accessibility services and the name is read once, as the gallery hides its row label. On
/// macOS a form shows a field's title as a label, so the field's own is hidden there and the
/// row's label stands in.
private struct FormRow<Content: View>: View {
    let label: String
    @ViewBuilder let content: Content

    var body: some View {
        LabeledContent {
            #if os(macOS)
            content.labelsHidden()
            #else
            content
            #endif
        } label: {
            #if os(iOS)
            Text(label).accessibilityHidden(true)
            #else
            Text(label)
            #endif
        }
    }
}

private enum Focus: Hashable {
    case name, email, password, passwordEye, note, code, codeEye, nickname, error, search
}

/// The search field: a magnifier, the field with the system's Search key and, while it holds
/// text, a clear button. `.searchable` is a navigation bar's field, not a row's, so the row is
/// composed from the system's controls.
private struct SearchBox: View {
    @Binding var text: String
    var focus: FocusState<Focus?>.Binding

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            TextField(FieldsModel.searchPlaceholder, text: $text)
                .focused(focus, equals: .search)
                .submitLabel(.search)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
                .autocorrectionDisabled()
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(FieldsModel.searchClearLabel)
            }
        }
    }
}

/// A field with the message under it in Caption, in the system's red, while there is one.
private struct ErrorLabeled<Content: View>: View {
    let message: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            content
            if let message {
                // Hidden from accessibility: the field carries the message as its hint.
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .accessibilityHidden(true)
            }
        }
    }
}

/// A secret field: a `SecureField`, or a `TextField` while shown, and the eye ("Show" or "Hide",
/// the system's text button) that swaps them. `label` is the eye's name to accessibility
/// services. With `doneOnReturn`, Return is Done: it masks the secret and gives up the focus.
private struct SecretBox: View {
    @Binding var text: String
    let name: String
    @Binding var shown: Bool
    let label: String
    var focus: FocusState<Focus?>.Binding
    let field: Focus
    let eye: Focus
    let doneOnReturn: Bool

    var body: some View {
        HStack(spacing: 0) {
            if shown {
                // SwiftUI has no revealed secure field: this one has secure entry off.
                TextField(name, text: $text)
                    .focused(focus, equals: field)
                    .modifier(SecretTraits())
                    .modifier(ReturnKey(done: doneOnReturn ? finish : nil))
            } else {
                SecureField(name, text: $text)
                    .focused(focus, equals: field)
                    .modifier(SecretTraits())
                    .modifier(ReturnKey(done: doneOnReturn ? finish : nil))
            }
            eyeButton
        }
    }

    /// Done: masks a shown secret and closes the keyboard.
    private func finish() {
        shown = false
        focus.wrappedValue = nil
    }

    /// Both words are in the eye and only one shows, so the eye is as wide as the wider word in
    /// both states and a tap moves nothing. As in the gallery, the focus stays on the field if it
    /// was there; a show with the focus elsewhere gives it to the eye.
    private var eyeButton: some View {
        Button {
            let hadFocus = focus.wrappedValue == field
            shown.toggle()
            if hadFocus {
                // The swap drops the focus; the field gets it back.
                focus.wrappedValue = field
            } else if shown && focus.wrappedValue != eye {
                focus.wrappedValue = eye
            }
        } label: {
            ZStack {
                Text(FieldsModel.showWord).opacity(shown ? 0 : 1)
                Text(FieldsModel.hideWord).opacity(shown ? 1 : 0)
            }
            .font(.subheadline)
        }
        .buttonStyle(.borderless)
        .focused(focus, equals: eye)
        .accessibilityLabel(label)
        .accessibilityAddTraits(shown ? .isSelected : [])
    }
}

/// What a secret field asks of the keyboard, as far as SwiftUI can: no autocorrection, and
/// Writing Tools off where the system has them (iOS 18, macOS 15). On iOS also ASCII keys and no
/// capitals; a Mac has no software keyboard layouts.
private struct SecretTraits: ViewModifier {
    @ViewBuilder
    func body(content: Content) -> some View {
        #if os(iOS)
        let traits =
            content
            .keyboardType(.asciiCapable)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        #else
        let traits = content.autocorrectionDisabled()
        #endif
        if #available(iOS 18, macOS 15, *) {
            traits.writingToolsBehavior(.disabled)
        } else {
            traits
        }
    }
}

/// Return as Done with `done`, or the system's Return with none.
private struct ReturnKey: ViewModifier {
    let done: (() -> Void)?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let done {
            content.submitLabel(.done).onSubmit(done)
        } else {
            content
        }
    }
}

/// The echo line: Caption, secondary, above the note.
private struct EchoLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The note: a `TextEditor` that grows from 3 lines to 8, then scrolls itself. Hidden `Text`s of
/// the same words set the height, because a `TextEditor` has no line limits: three empty lines
/// are its least, the text at most 8 lines its most.
private struct NoteEditor: View {
    @Binding var text: String
    let placeholder: String
    var focus: FocusState<Focus?>.Binding

    var body: some View {
        // The hidden Texts set the height; the editor and the placeholder are their overlay, so
        // they never make the row taller than 8 lines.
        ZStack(alignment: .topLeading) {
            Text("\n\n\u{200B}")
            Text(text + "\u{200B}").lineLimit(8)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .hidden()
        .accessibilityHidden(true)
        .overlay(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                TextEditor(text: $text)
                    .focused(focus, equals: .note)
                    .scrollContentBackground(.hidden)
                    // A TextEditor insets its text by 5 points sideways (and, on iOS, 8 down);
                    // the row's own padding replaces both.
                    .padding(.horizontal, -5)
                    #if os(iOS)
                    .padding(.vertical, -8)
                    #endif
                    .accessibilityLabel(placeholder)
                if text.isEmpty {
                    Text(placeholder)
                        .foregroundStyle(.secondary)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
        }
    }
}
