import SwiftUI

/// The gallery's Fields page as a grouped `Form`.
struct FieldsPage: View {
    @State private var model = FieldsModel()
    @State private var emailError: String?
    @State private var password = ""
    @State private var showPassword = false
    @State private var code = ""
    @State private var showCode = false
    @State private var nickname = ""
    @State private var nicknameOn = true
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

    /// SwiftUI has no read-only `TextField`, so this is a `Text`.
    private var readOnlyRow: some View {
        Text(FieldsModel.readOnlyText)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(FieldsModel.placeholders[6])
            .accessibilityValue(FieldsModel.readOnlyText)
    }

    private func header(_ index: Int) -> some View {
        Text(FieldsModel.sections[index].0).textCase(nil)
    }
}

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

private struct ErrorLabeled<Content: View>: View {
    let message: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            content
            if let message {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .accessibilityHidden(true)
            }
        }
    }
}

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
                // SwiftUI cannot reveal a `SecureField`.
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

    private func finish() {
        shown = false
        focus.wrappedValue = nil
    }

    private var eyeButton: some View {
        Button {
            let hadFocus = focus.wrappedValue == field
            shown.toggle()
            if hadFocus {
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

private struct EchoLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct NoteEditor: View {
    @Binding var text: String
    let placeholder: String
    var focus: FocusState<Focus?>.Binding

    var body: some View {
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
