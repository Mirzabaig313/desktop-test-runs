# Signing and distributing an Apple app

After this guide you know what `framebind build ios` and `framebind build mac` do with signing, which identity and profile each way of running or shipping an app needs, what the privacy manifest check refuses, and what the tool leaves to you. It follows [section 1.7 of Building an app](building-an-app.md#17-an-app-for-the-iphone-and-the-mac), which covers `create`, `build` and `run`.

## What the tool leaves to you

- **The App Store and TestFlight.** The tool builds the `.ipa` with `swiftc`, not with Xcode's archive step, and does not upload it. App Store Connect may refuse its form.
- **Notarising a Mac app.** The steps are Apple's, below.
- **The Mac App Store.** The tool makes no `.pkg` and puts no entitlements into a Mac signature.

## What the tool does with signing

- **Ad hoc is the default.** With no `--sign`, `codesign --force --sign -` signs the bundle. An ad-hoc app runs on the Mac that built it and in the iOS Simulator, and no iPhone runs it. `--sign -` is ad hoc under the hardened runtime, and only `build mac` takes it: `build ios` and `build ios-sim` refuse it with exit 64.
- **`--sign <identity>` passes the identity's name to `codesign` as one argument.** `codesign` finds the key in the Keychain. The tool reads no key, certificate or password and does not open the Keychain. It never prints the name: `-v` shows `<identity>` in its place, a named signature's output is dropped because `codesign` repeats the name when it fails, and a failure prints one fixed sentence (`codesign failed; its output is not kept, because it names the identity; framebind doctor counts your signing identities, and --sign=- signs ad hoc`). An identity that starts with `--` is refused. `framebind doctor` prints how many identities of each kind the Keychain holds, never a name.
- **`--profile <file>` is for an iPhone build only.** `build ios` takes `--sign` and `--profile` together or neither. The file is a provisioning profile (`.mobileprovision`) of 1 MiB or less. The tool copies it into the bundle as `embedded.mobileprovision`, decodes it with `security cms -D -i <file>` (the only `security` call a build makes; `doctor` runs `security find-identity`), reads its `Entitlements` with `plutil`, and signs with `codesign --entitlements`. The decoded profile and the entitlements are written to files readable by their owner alone in `target/apple/ios/`. The decoded profile is removed right after it is read, and the entitlements file when `codesign` returns, on every error too. A Ctrl-C or a kill while `codesign` runs leaves the entitlements file, readable by its owner alone, in `target/apple/ios/` until the next `build ios` or `run ios` empties that folder. Nothing read from the profile is printed or logged.
- **The profile's application identifier must fit `apple.id`.** It is `<team>.<apple.id>`, or a wildcard (`<team>.*` or `<team>.<prefix>.*`) that covers it; the tool then puts `apple.id` in the wildcard's place in the entitlements, as Xcode does. Another identifier is exit 2 before the build starts: "the provisioning profile is for another app id than apple.id in framebind-apple.properties; make a profile for that id or change apple.id". The team part is 10 capital letters and digits.
- **`codesign --verify --deep --strict` runs after every signature**, on all three routes.
- **The tool does not make certificates or profiles, notarise, or upload.** There is no `notarytool` or `altool` call in it.
- **`apple.team` checks the profile's team.** Set `apple.team` in `framebind-apple.properties` to your 10-character team id (capital letters and digits). With `--profile`, the tool then reads the decoded profile's `TeamIdentifier` array (up to 8 entries) and stops before `codesign`, with exit 2, when the key's value is not among them: "apple.team in framebind-apple.properties is not a team of the provisioning profile; use a profile of that team or change apple.team". The sentence quotes no team id. A profile with no `TeamIdentifier` is refused too. An empty or missing `apple.team` skips the check, and nothing else reads the key: signing takes the identity's name and the profile. The team is never taken from the application identifier's prefix. The check ran on stand-ins for `security` and `plutil` only.

## Passwords on the iPhone: your website

A field with an autofill hint ([building-an-app.md](building-an-app.md), section 10) tells iOS what it holds. For iOS to suggest the passwords saved for your app, and to suggest a new one, the app and your website must name each other. Without that the user can still open the whole list with the key icon ([About the Password AutoFill workflow](https://developer.apple.com/documentation/security/about-the-password-autofill-workflow)).

1. **The website names the app.** Serve this file at `https://example.com/.well-known/apple-app-site-association`: that name with no extension, over HTTPS with a valid certificate and no redirect. The entry is the application identifier prefix (most often your team id), a dot and `apple.id`:

   ```json
   { "webcredentials": { "apps": ["ABCDE12345.com.example.app"] } }
   ```

2. **The app names the website.** Its signature carries the entitlement `com.apple.developer.associated-domains`, a list with `webcredentials:example.com`. A subdomain needs an entry and a file of its own. Turn on the Associated Domains capability for your app id in your Apple Developer account and make a new profile.
3. **Wait for Apple's copy.** iOS fetches the file through Apple's servers when the app is installed, not from your site.

Apple's pages: [Supporting associated domains](https://developer.apple.com/documentation/xcode/supporting-associated-domains), [Associated Domains Entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.associated-domains).

**Not solved: step 2 with `framebind build ios`.** The tool signs with the entitlements of the profile as they are, and has no setting for your domains. A profile is a list of what an app may claim, and may hold a wildcard where the app's own signature needs the value ([TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)); Xcode fills those in from the app's entitlements file ([TN2415](https://developer.apple.com/library/archive/technotes/tn2415/_index.html)). So do not count on a build signed by the tool to name your domain. Read what it carries with `codesign -d --entitlements - <the .app>`.

## Which way to sign

| You want | You need | Command | State in 0.1.0 |
| --- | --- | --- | --- |
| Run on the Mac you build on | nothing | `framebind run mac` | Works, ad hoc signed |
| Run in the iOS Simulator | a booted simulator | `framebind run ios-sim` | One command |
| Run on your own iPhone | an Apple Development identity and a development profile that lists the iPhone | `framebind run ios --device <name or identifier> --sign <identity> --profile <file>` | One command |
| TestFlight or the App Store | an Apple Distribution identity and an App Store profile, in the paid program | `framebind build ios release --sign <identity> --profile <file>`, then Apple's upload tool | You upload it. App Store Connect may refuse the form of the `.ipa` |
| Give a Mac app to others outside the store | a Developer ID Application identity, in the paid program | `framebind build mac release --sign <identity>`, then the steps below | You notarise it |
| The Mac App Store | the App Sandbox, store signing and a package | no command | Not supported by the tool |

### Development on an iPhone

You need an Apple Development identity in your Keychain and a provisioning profile that lists the iPhone and your app's identifier. `framebind doctor` counts the identities; "Sign in with your Apple ID in Xcode's Accounts settings" is its fix line. The tool does not create a profile and does not look in Xcode's folders for one: you give it the file with `--profile`.

The iPhone must be unlocked, trust the Mac, have Developer Mode on and be in the profile; a `devicectl` failure prints that list. `run ios` always needs `--device`, and `xcrun devicectl list devices` shows the names and identifiers. A run shows the app's standard output and error only.

### The App Store

An App Store build needs an Apple Distribution identity and an App Store profile for the app's identifier, both from the paid Apple Developer Program. `framebind build ios release --sign <identity> --profile <file>` makes `target/apple/ios/<executable>.ipa`. Name `release`: `build` makes a debug build when no profile word is given. Upload it with Apple's own upload tool. App Store Connect may refuse the form of an `.ipa` that Xcode did not make.

`ITSAppUsesNonExemptEncryption` is the app's own answer, not the framework's, and `apple/App/iOS/Info.plist` does not hold it. Add the key there if your app answers it: the build copies that file and sets only the keys listed in section 1.7. `doctor`'s Xcode version row fails below Xcode 26, which the tool takes as App Store Connect's minimum.

### Developer ID and notarisation

`framebind build mac release --sign "<Developer ID Application identity>"` signs with `codesign --force --sign <identity> --options runtime`. That gives the hardened runtime and nothing else: no secure timestamp, no entitlements, no sandbox. Notarisation needs a secure timestamp, so a `--sign` build is not ready for `notarytool` as it stands. The remaining steps are Apple's:

1. Sign again with a timestamp: `codesign --force --options runtime --timestamp --sign <identity> <app>`.
2. Zip the app (`ditto -c -k --keepParent <app> <zip>`), submit the zip with `xcrun notarytool submit`, and wait for the result. `xcrun notarytool --help` lists how to give your credentials; the tool stores none and prints none.
3. Staple the ticket to the app with `xcrun stapler staple <app>`.

Apple's page says Developer ID software built after 2019-06-01 must be notarised, and notarisation needs the hardened runtime.

The hardened runtime needs no entitlement for the Framebind host: the Metal backend compiles its shaders from source when a device opens, and that compile ran under the hardened runtime without `com.apple.security.cs.allow-jit` or `com.apple.security.cs.disable-library-validation` (a debug build of the gallery, ad hoc signed with the runtime, `--check` passed).

### The Mac App Store

The Mac App Store requires the App Sandbox. The tool adds no sandbox entitlement and `build mac` takes no `--profile`, so sign and package such a build with Apple's tools. The host works under the sandbox and under the hardened runtime, each on its own:

- **The sandbox:** the system's font folders open, and secret buffers can be locked in memory.
- **The hardened runtime:** no entitlement is needed, as above.

A sandboxed app that uses the HTTPS plugin needs the entitlement `com.apple.security.network.client`. A Mac app that uses the secure store plugin, sandboxed or not, needs a provisioning profile and its entitlements, or every call of the store is `NotSigned`; `build mac --sign` passes neither, so sign the built app again with Apple's tools ([the steps](building-an-app.md#sign-a-mac-app-for-the-store)).

## The privacy manifest

`apple/App/PrivacyInfo.xcprivacy` is the app's privacy manifest. `create` writes it with no tracking, no tracking domains, no collected data and one declared API category, system boot time with reason `35F9.1`: the Swift shell reads `ProcessInfo.systemUptime` to order events inside the app, and the time is never sent. The framework's entry sits between the comments "Framebind: begin" and "Framebind: end". Leave it as it is, add your own entries after it, and declare in `NSPrivacyCollectedDataTypes` what your app collects.

Apple refuses an upload from App Store Connect that uses an API of its required-reason list without a declared reason, for iOS and iPadOS. macOS is not in that list, so `build mac` copies no manifest and runs no check. `build ios` and `build ios-sim` do both before they sign:

- The manifest is copied to the bundle's root and checked with `plutil -lint`.
- The executable is read with `nm -u` and `strings -a` for each of the 28 names of Apple's list (file timestamps, system boot time, disk space, active keyboards, user defaults), and each one found needs its category declared with at least one reason. A category that is not Apple's, or a reason that is not one Apple gives for that category, fails the build. A failure is exit 1 and one line that names each problem, for example `PrivacyInfo.xcprivacy: _stat needs NSPrivacyAccessedAPICategoryFileTimestamp`, and what to declare.
- A name reached only through `dlsym` is not seen.
- The build links with `-dead_strip`, which takes out the parts of std and `objc2` that nothing calls, with their `stat`, `lstat` and `fstatat`.

**The `_fstat` exception.** One import stays undeclared: `_fstat`. Its callers are std's backtrace printer and two lookups of the system's version (std's and `objc2`'s), which read `SystemVersion.plist` when the version sysctl fails, and always in the simulator. No reason on Apple's list fits those reads. The build lets `_fstat` pass only from those callers, found by reading the executable's disassembly, and prints, unless `FileTimestamp` is declared:

```
kept undeclared: _fstat (no reason of Apple's list fits the two version lookups, and its callers stay linked)
```

Any other caller of `_fstat`, your own `std::fs::read` included, fails the build unless the file timestamp category is declared. Limits of the reading: a function held as a plain pointer or in a table of data is not seen, and neither is a call that `otool` shows as a bare address. App Store Connect may refuse the undeclared `_fstat`. `C617.1` covers files inside the app's container, so it may fit the backtrace printer's read of the app's own executable, and it does not fit the version lookups. Apple has a form for proposing a new reason. The template does not declare it.

**An app that reads its own files** declares the file timestamp category. `std::fs::read`, `std::fs::metadata` and `std::fs::create_dir` reach `_fstat` or `_stat`, which are on Apple's list. Add this after "Framebind: end":

```xml
<dict>
	<key>NSPrivacyAccessedAPIType</key>
	<string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
	<key>NSPrivacyAccessedAPITypeReasons</key>
	<array>
		<string>C617.1</string>
	</array>
</dict>
```

`C617.1` is Apple's reason for files inside the app's own container. The build knows only that a reason is on Apple's list: whether it fits what your app does is for you to check, in [Apple's list](https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitype).

The build also refuses an archive whose `nm -u` lists `UIAccessibilityTraitToggleButton`, `UIAccessibilitySpeechAttributeAnnouncementPriority` or `UIAccessibilityPriorityHigh`: they exist from iOS 17, and a static reference would stop the app at launch on iOS 16.

## Where each fact comes from

The required-reason check is `crates/framebind-cli/src/apple/privacy.rs` and `fstat.rs`; signing is `crates/framebind-cli/src/apple/signing.rs` and `profile.rs`.
