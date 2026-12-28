# Releasing Framebind

After this guide you know how a version of Framebind goes public: which keys and tokens to make, which command comes when, what each step can still undo, and what to do when one stops in the middle. It is written for somebody who has never published a package. The commands say `0.1.0`; put your version in its place.

Three places take a release:

| Place | What goes there | Tool |
| --- | --- | --- |
| [Maven Central](https://central.sonatype.com) | the Kotlin libraries `dev.framebind:host`, `:plugin-https`, `:plugin-connectivity`, `:plugin-file-picker`, `:plugin-notifications` and `:plugin-secure-store`, and the Gradle plugin `dev.framebind.app` | `scripts/publish-central.ts` |
| [Gradle Plugin Portal](https://plugins.gradle.org) | the Gradle plugin `dev.framebind.app` once more, where people look for plugins | `./gradlew :build-logic:publishPlugins` |
| [crates.io](https://crates.io) | every Rust crate of the workspace that is not marked `publish = false` | `scripts/publish-crates.ts` |

Only you run these. No key, password or token belongs in a file of the repository or in a command line.

A first release has three stages: the [preparation](#preparation) (steps 1 to 4), the [release commit and the plugin's review](#the-release-commit-and-the-plugins-review) (steps 5 to 9, then days of waiting, if you choose to), and [the day](#the-day) (steps 10 to 14, about six hours). Run every command from the folder that holds `Cargo.toml` and `scripts/`.

## What can be undone

| Step | Undo |
| --- | --- |
| `publish-crates.ts` without `--upload`, `publish-central.ts bundle` | nothing to undo: they send nothing |
| Pushing the release commit (step 5) | no: who has read the names and the code has read them |
| `publish-central.ts upload` | yes: `drop <id>` throws the deployment away; nobody saw it |
| `publishPlugins` | no: a version on the Plugin Portal is fixed |
| `publish-crates.ts --upload` | no: a version is never replaced. `cargo yank` only stops new projects from choosing it. crates.io lets an owner delete a crate only when no other crate there needs it (and, after 72 hours, when it has one owner and few downloads), so most of ours cannot be deleted |
| `publish-central.ts release` | no: a version on Maven Central cannot be changed or deleted |

A mistake found after a published version is corrected with a new version, on all three places, since the crates, the host and the plugin carry one version.

Two gaps are part of this order. On the Plugin Portal the Gradle plugin is public alone from its acceptance until the day. And an app made with `framebind-cli` has no Android host to build with from the end of step 11 until step 12 shows `PUBLISHED`.

## Preparation

### 1. Ask crates.io for a higher limit

crates.io lets one account publish 5 new crates at once and then one every 10 minutes ([its limits](https://crates.io/docs/rate-limits)). For 0.1.0 that is a wait of 10 minutes for every crate after the fifth: with 35 crates, 30 waits, about 5 hours. The dry run of step 4 prints the number and the time. New versions of crates that exist have a wider limit: 30 at once, then one a minute, so a later release takes a few minutes.

The crates.io team can raise the number for one account, for a time. Its page says it does so "in exceptional circumstances" only, so plan the day as if the answer is no. Write to [help@crates.io](mailto:help@crates.io) from the address your crates.io account has:

> Subject: Publish rate limit for the first release of a workspace
>
> Hello,
>
> on [DATE] I plan the first release of [PROJECT], an open source [ONE LINE ABOUT IT]: [REPOSITORY URL].
> It is one workspace of [NUMBER] new crates that depend on each other, all named [PREFIX]-*. With the limit for new crates (5 at once, then one every 10 minutes) the release takes about [HOURS] hours, and in that time only a part of it can be used.
>
> Could you raise the limit for new crates to [NUMBER] for my account [CRATES.IO LOGIN] on that day? If not, I publish within the normal limit.
>
> Thank you,
> [NAME]

### 2. Make the signing key

Maven Central takes signed files only. The signature is made with a GPG key: a secret half that stays with you, and a public half that everybody can fetch.

1. Install GnuPG: `brew install gnupg` on a Mac; most Linux systems have it. `gpg --version` shows it is there. Then run `bun test scripts/publish-central.test.ts`: with GnuPG installed it also checks the release tool with a real throwaway key, in a temporary folder that it deletes. Every test must pass.
2. Run `gpg --full-generate-key` and answer:

   | Question | Answer | Why |
   | --- | --- | --- |
   | What kind of key | `RSA (sign only)` (number 4) | the key only signs, and it is the *primary* key, the one kind Maven Central can check. Do not add a signing subkey: the bundle check refuses its signatures |
   | Keysize | `4096` | |
   | Key is valid for | `2y` | two years; you can extend it later with the passphrase |
   | Is this correct | `y` | |
   | Real name, Email address | what the public may see | both are in the public key for good. A project name and a project address are fine |
   | Comment | empty | |
   | Passphrase | a long one, kept in a password manager | without it the secret key is useless to a thief |

3. Show the key: `gpg --list-secret-keys --keyid-format long`. The line of 40 letters and digits is the **fingerprint**. Below, `<fingerprint>` stands for it. It is not secret.
4. Keep the **revocation certificate**. GnuPG wrote it when it made the key: `~/.gnupg/openpgp-revocs.d/<fingerprint>.rev`. With it you can tell the world that the key is no longer yours, also when you lost the key or its passphrase. Copy it to a place that is not this computer (a USB stick, a printout). Whoever has it can only end the key, not sign with it.
5. Back up the secret key, straight to a USB stick or another place outside this computer:

   ```
   gpg --armor --export-secret-keys --output <path of the USB stick>/framebind-secret-key.asc <fingerprint>
   ```

   Never write it into the repository's folder: nothing there keeps `git add` from taking it along.
6. Send the public key to a key server, where Central looks for it: `gpg --keyserver keyserver.ubuntu.com --send-keys <fingerprint>`. Central also reads `keys.openpgp.org` and `pgp.mit.edu`. What is on a key server stays there.
7. Ask whether the servers have it:

   ```
   bun scripts/publish-central.ts key <fingerprint>
   ```

   It only reads, and asks each of the three servers ten times. `keyserver.ubuntu.com` can answer "not found" for a while after sending: several machines stand behind the name, and they do not all have the key at once. Wait until it answers 10 of 10, and look again right before step 8.

### 3. Open the accounts

1. **Maven Central.** Sign in at [central.sonatype.com](https://central.sonatype.com). Under Namespaces, `dev.framebind` must read "Verified". That rests on a DNS TXT record of `framebind.dev`; leave the record in place.
2. **crates.io.** Sign in at [crates.io](https://crates.io) with GitHub. In [the settings](https://crates.io/settings/profile), the email address must be verified, or no crate can be published. Note your login: the tool asks for it.
3. **Gradle Plugin Portal.** Register at [plugins.gradle.org](https://plugins.gradle.org).

Make no token yet: each one is made right before the step that needs it, so it lies around for a short time.

### 4. Rehearse

With a commit checked out and nothing changed in the tree:

```
bun scripts/publish-crates.ts --commit <commit id>
```

This is a dry run, and it uploads nothing. It checks that the tree is clean and at that commit, that every crate name is free or yours, and that each crate builds from its own package. It ends with the order and the time. Correct what it names before you go on.

Do this before you log in to crates.io. The builds run code of every dependency, and a token on this computer can be read by it (step 10).

## The release commit and the plugin's review

### 5. Commit, tag and push

The POMs, the crates and the plugin all point to the public repository, and the Plugin Portal's reviewers open it. So the release commit is public before anything else is.

1. Bring the changelog, the version and the lines of the table below up to date and commit. `git status` shows nothing after it.
2. Tag it: `git tag -a v0.1.0 -m "Framebind 0.1.0"`. The release tools take this tag, or the commit's id; `HEAD` or a branch they refuse, since those move.
3. Run step 4 again, with `--commit v0.1.0`.
4. Push the commit and the tag: `git push origin main v0.1.0`.
5. Look at the repository's page without being signed in: the tag and the readme are there.

**The lines that change in the release commit of 0.1.0.** Until then they say that nothing is released. `<date>` is the day of the release.

| File | Line today | Line in the release commit |
| --- | --- | --- |
| `CHANGELOG.md` | the heading `## Unreleased (before 0.1.0)` | `## 0.1.0 (<date>)`, and below it: "The first public release. The entries below are the history before it; nobody has to migrate." |
| `docs/status.md`, title | `# Status:` with the last day of work | the date of the release |
| `docs/status.md`, "Platforms" | "Nothing is released; the first public release, 0.1.0, ships all five platforms" | "0.1.0, the first public release (<date>), ships all five platforms" |
| the same section, the table | the column "Still open for 0.1.0", and "the release steps" in Android's row | "Open", and "nothing of the list above" or what is open then |
| `docs/guides/app-agent-brief.md`, section 6 | the entry "A published release: until 0.1.0 is on crates.io, depend by path or git" | the entry goes |
| `docs/guides/extending.md`, section 11 | "Nothing is released, and [status] lists what each one lacks" | "[status] lists what each one lacks" |
| the same guide, section 13.2 | "by version from crates.io once 0.1.0 is published there, and by path or git before that" | "by version from crates.io" |
| `docs/desktop-capabilities.md`, the row "Stable 1.0 or later API" | "no: not released" | "no: 0.1.0" |

`README.md`, `docs/framework.md` and `docs/guides/grapheneos.md` are worth one more look for a sentence that the release makes untrue.

> **From this push on, the names are public.** Everybody can read the names of the crates, and a free name on crates.io belongs to whoever publishes it first. The crates follow in step 11, days later when you wait for the review. The tool notices a name that was taken and stops, and it cannot bring it back. Two things make this time shorter: push only when steps 6 to 9 can follow the same day, or publish [a release candidate first](#a-release-candidate-first-optional).

### 6. Build and sign the Kotlin libraries and the Gradle plugin

Tell Gradle which key to use, in `~/.gradle/gradle.properties`, the file in your home folder, never the one in the repository:

```
signing.gnupg.keyName=<fingerprint>
```

Then:

```
(cd android && ./gradlew -Pframebind.sign=true :host:publishReleasePublicationToStagingRepository :plugin-https:publishReleasePublicationToStagingRepository :plugin-connectivity:publishReleasePublicationToStagingRepository :plugin-file-picker:publishReleasePublicationToStagingRepository :plugin-notifications:publishReleasePublicationToStagingRepository :plugin-secure-store:publishReleasePublicationToStagingRepository :build-logic:publishAllPublicationsToStagingRepository)
```

GnuPG asks for the passphrase in a window. The task names say "publish", and the files go to folders on this computer only, one `build/staging-repo` for each library and one for the plugin.

### 7. Make the bundle

```
bun scripts/publish-central.ts bundle --version 0.1.0 --key <fingerprint> \
  android/host/build/staging-repo \
  plugins/https/android/build/staging-repo \
  plugins/connectivity/android/build/staging-repo \
  plugins/file-picker/android/build/staging-repo \
  plugins/notifications/android/build/staging-repo \
  plugins/secure-store/android/build/staging-repo \
  android/build-logic/build/staging-repo
```

No network and no token. It checks every signature against your key, every checksum, the sources and javadoc JARs and the POM fields that Central asks for. Then it prints each file, writes `target/central/framebind-0.1.0.zip`, and ends with the zip's SHA-256. With one problem anywhere it writes nothing and lists them all.

The last folder holds the Gradle plugin and its marker, `dev.framebind.app:dev.framebind.app.gradle.plugin`, by which Gradle finds a plugin in any Maven repository. A new app looks on Maven Central before it asks the Plugin Portal.

### 8. Send the bundle, not yet public

1. Run `bun scripts/publish-central.ts key <fingerprint>` once more. Go on only when `keyserver.ubuntu.com`, where you sent the key, answers 10 of 10: Central may ask at any moment, and refuses the signatures when the key is not there.
2. Get the **Central token**: open [central.sonatype.com/usertoken](https://central.sonatype.com/usertoken), choose "Generate User Token", and give it a name and an expiry of a few days. You get a user name and a password, shown once.
3. Put them into the Mac's keychain, as one line with a colon between: run

   ```
   security add-generic-password -a central -s framebind-central-portal -T "" -w
   ```

   and paste `<user name>:<password>` at its question (twice; it does not show). `-T ""` takes away the access that the program which made the entry has by default, so by the manual page of `security` macOS asks you before the entry is read. Without `--keychain`, and on every other system, the commands below ask for the line each time instead. To replace the entry, first run `security delete-generic-password -a central -s framebind-central-portal`.
4. Send the bundle:

   ```
   bun scripts/publish-central.ts upload target/central/framebind-0.1.0.zip --keychain
   ```

   It prints the SHA-256 of what it sends. Compare it with the one `bundle` printed: `upload` takes any zip, and only the same number says that it is the one that was checked.

It prints a **deployment id**. Write it down. Then it waits for Central's own checks:

- `VALIDATED`: Central accepts the files. Nobody can see them.
- `FAILED`: it prints every error. Correct the cause and run `drop <id>`. When the correction changes a file of the repository, go on as "When the review asks for a change" says below; else start again at step 6.

`bun scripts/publish-central.ts status <id> --keychain` asks at any time.

### 9. Publish the Gradle plugin and wait for its review

1. Take the API key from your profile at [plugins.gradle.org](https://plugins.gradle.org). Put `gradle.publish.key` and `gradle.publish.secret` into `~/.gradle/gradle.properties` in your home folder. The file is plain text, and every Gradle build on this computer can read it, so keep the key there only as long as you need it.
2. Publish:

   ```
   (cd android && ./gradlew :build-logic:publishPlugins)
   ```

3. Take the two lines out of the file again.

A person reviews the first version of a plugin, which takes days. No app waits for it: from step 12 on Gradle finds the plugin on Maven Central. So choose:

- **Wait for the review**, with the deployment of step 8 in `VALIDATED`. A change the review asks for can still go into this version. Change nothing in the release commit while you wait.
- **Go on with [the day](#the-day) at once.** A change the review asks for then needs a new version of everything, since what is public stays as it is.

**When the review asks for a change**, the release commit is not the release any more, since everything is made from one commit:

1. `drop` the Central deployment.
2. Make the change, commit it, move the tag to the new commit (`git tag -a -f v0.1.0 -m "Framebind 0.1.0"`) and push both (`git push origin main` and `git push --force origin v0.1.0`; moving the tag is fine as long as no version is public).
3. Go through steps 6 to 9 again: sign, bundle, upload, plugin. If the Plugin Portal does not take the same version a second time, raise the version of everything.

## The day

It begins when the Plugin Portal has accepted the plugin, or at once when you chose not to wait for it. Take a day with six free hours, check out the release tag, and change nothing in the tree until the end.

### 10. Log in to crates.io

1. Open [crates.io/settings/tokens](https://crates.io/settings/tokens) and make a token with the scopes **publish-new** and **publish-update** and nothing else, for the crates `framebind-*`, with an expiry of a day or two.
2. Run `cargo login` and paste the token at its question.

cargo writes the token as plain text into `~/.cargo/credentials.toml`. Every program you start can read it there, also the build scripts of the dependencies, which run in step 11. That is why the token can do little and lives for a short time, and why step 14 takes it away. The release tool itself never reads it.

### 11. Publish the crates

Keep the computer awake, on power and online: on a Mac, `caffeinate -i` in front does it.

```
caffeinate -i bun scripts/publish-crates.ts --commit v0.1.0 --upload --owner <your crates.io login>
```

It repeats every check of the dry run, shows the order and the time, and asks you to type the version. After that it publishes one crate after the other, each once the index shows the ones it needs. When crates.io says "too many", it waits until the time crates.io names and goes on by itself. Each line says how many are left and when it is done.

Before each upload it looks up every name that is still to come, after each upload it asks who owns the crate, and at the end it asks once more for all of them. It is finished when it says `All 35 crates are on crates.io and belong to <your login>`, with the number of that day.

The order comes from the manifests. For the 35 crates of 0.1.0 it is this one, all names with `framebind-` in front, and the first five go at once:

| Crates | |
| --- | --- |
| 1 to 5 | `accesskit-android`, `layout`, `portal`, `render`, `text` |
| 6 to 13 | `core`, `host`, `android`, `apple`, `image-decoder`, `linux`, `motion`, `notice-center` |
| 14 to 22 | `plugin-connectivity`, `plugin-file-picker` and `plugin-https`, each followed by its `-apple` and its `-desktop` |
| 23 to 25 | `plugin-notifications`, `plugin-notifications-apple`, `plugin-notifications-desktop` |
| 26 to 28 | `plugin-secure-store`, `plugin-secure-store-apple`, `plugin-secure-store-desktop` |
| 29 to 34 | `settings`, `test`, `widgets`, `look-glass`, `windows`, `desktop` |
| 35 | `cli` |

So nobody can make an app before the last one is there: `framebind-cli` comes at the end.

### 12. Release on Maven Central

If the token of step 8 has expired, make a new one the same way. Then:

```
bun scripts/publish-central.ts release <id> --keychain
```

It shows what the deployment holds and asks you to type the version. Central then takes a while to copy the files; the command waits for `PUBLISHED`, and `status <id>` asks later.

### 13. Look at each page

- `https://crates.io/crates/framebind-core`, `framebind-widgets`, `framebind-plugin-notifications`, `framebind-plugin-secure-store` and `framebind-cli`: the version, the owner, the readme, the licence, the repository link. The documentation on docs.rs is built after the upload and can take longer.
- `https://central.sonatype.com/artifact/dev.framebind/host`, and the same for `plugin-https`, `plugin-connectivity`, `plugin-file-picker`, `plugin-notifications` and `plugin-secure-store`.
- `https://plugins.gradle.org/plugin/dev.framebind.app`.
- On a computer without this repository: `cargo install framebind-cli`, `framebind create` and a build of the new app.

### 14. Take the keys away

| What | Where |
| --- | --- |
| the crates.io token | `cargo logout`, and delete it at [crates.io/settings/tokens](https://crates.io/settings/tokens) |
| the Central token | delete it at [central.sonatype.com/usertoken](https://central.sonatype.com/usertoken) |
| its keychain entry | `security delete-generic-password -a central -s framebind-central-portal` |
| the Plugin Portal key | `gradle.publish.key` and `gradle.publish.secret` out of `~/.gradle/gradle.properties` |

The signing key stays, for the next release.

## When something stops in the middle

| What happened | What to do |
| --- | --- |
| `publish-crates.ts` stopped, was stopped with Ctrl-C, or the computer slept or restarted | Run the same command again, with the same `--owner`, at the same commit and with the same Rust version. It reads from crates.io which crates are there, skips those that are yours with the content made here, and goes on |
| "the name ... now belongs to somebody else", or "belongs to ..., not to ..." | Somebody took a name. **Stop:** publish nothing more, and do not release the Central deployment, since what is published cannot be taken back and a release with a stranger's crate in it is not safe to use. First check that you gave your own login. Then write to [help@crates.io](mailto:help@crates.io): the name, the public repository, the time of its first push, and that the crate is part of a release that is under way. What follows depends on the answer; a crate that got another name needs a new version of everything |
| "with other content than the package made here" | Before the first upload: the version was published from another commit. In the middle: the tree or the Rust version is not the one the first crates were made with. Go back to it. Do not go on with other content; when you cannot go back, raise the version and start the release again |
| "crates.io did not accept the login" | The token is missing, expired or lacks a scope, or the email address is not verified. Step 10, then the same command |
| crates.io or the network does not answer | Run the same command again later. An upload whose answer was lost counts when the crate is there and yours |
| `upload` lost its answer | Look at [the deployments page](https://central.sonatype.com/publishing/deployments) first: the bundle may be there. Take its id from there, or send it again. A second copy can be dropped |
| Central finds no public key | Run `key <fingerprint>` until a server answers 10 of 10, `drop` the deployment and send the same zip again |
| Central's checks do not end | `status <id>` later. Nothing is public |
| `release` lost its answer | `status <id>`: `PUBLISHING` or `PUBLISHED` means that it worked |
| A bug is found after some crates are published | What is published stays. Correct the bug, raise the version of everything, drop the Central deployment if it is not released, and release the new version. Yank the crates of the broken version (`cargo yank --version 0.1.0 <crate>`) once the new ones are there |
| The secret key or its passphrase is lost or stolen | Import the revocation certificate (`gpg --import <fingerprint>.rev`; GnuPG put a colon in front of its first line, which you delete first), send the key to the key server again, and make a new key |

## A release candidate first (optional)

Whether 0.1.0 has one is not decided. A release candidate is a real, small release of the crates alone, `0.1.0-rc.1`, a few days before 0.1.0. It does two things:

- **It holds the names.** Once a crate exists, only its owners can publish it.
- **It makes the day short.** The crates of 0.1.0 are then new versions of existing crates, 30 at once and then one a minute: a few minutes in place of hours.

What it costs:

- `0.1.0-rc.1` of every crate is on crates.io for good. It can be yanked, and not deleted once other crates need it.
- The long wait is not saved, it moves: the crates of the release candidate are new, and it takes those hours. The names are open for that long too. Publish it before the repository's push, and nobody knows them until the first crate is there.
- It makes the code public, since a package holds the sources. Its page links to a repository that may still be empty.
- cargo gives nobody a release candidate without being asked: `cargo install framebind-cli` finds no version while the candidate is the only one, and takes 0.1.0 after that. To try it, somebody writes `cargo install framebind-cli --version 0.1.0-rc.1`.
- Its `framebind` tool makes apps that ask for the Android host and the Gradle plugin at `0.1.0-rc.1`. Those are not published with it, so an app for Android does not build; the other platforms need the crates only.
- crates.io's policy does not allow names held "for a prolonged period of time" without real activity. So it holds the real code, and 0.1.0 follows soon.

**What changes in the tree for it.** One commit, taken back after it:

| File | Change |
| --- | --- |
| `Cargo.toml` | `[workspace.package] version = "0.1.0-rc.1"` |
| `vendor/accesskit_android/Cargo.toml` | its own `version`: a test wants one version for all our crates |
| every `Cargo.toml` below `crates/`, `plugins/`, `examples/` and `vendor/` | each `version = "=0.1.0"` between our own crates becomes `"=0.1.0-rc.1"` |
| `crates/framebind-cli/src/create/templates/apple/FramebindHost/VERSION` | the one line `0.1.0-rc.1` |
| `crates/framebind-cli/src/doctor/tests/windows.rs` | the sentence `0.1.0 apps need Windows 10 version 1809 or newer`, the one test that names the version by hand |
| `Cargo.lock` and `fuzz/Cargo.lock` | written anew by cargo |

The rest follows by itself: the templates' versions and the tool's check of an app's version read the tool's own version, and the Gradle build reads the workspace's. The tests of `framebind-cli` (`tests/pins.rs`) find a line that was forgotten. The readme and the guides go on naming 0.1.0.

**The steps:** the changes above as a commit with the tag `v0.1.0-rc.1`; steps 4, 10 and 11 with that tag; then the commit that takes the changes back, and the release from step 5 on. In step 11 the names exist and are yours, so the summary says `new crates 0, new versions of existing crates 35`. Without `--owner <your crates.io login>` the dry run of step 4 then stops and asks for it.

## For a later release

- Every crate needs a new version, the ones without a change too (`framebind-accesskit-android` has a version line of its own): a package holds the commit it was made from, so an unchanged crate at an old version counts as other content.
- Give `--owner <your crates.io login>` to the dry run too. The names exist by then, and the tool checks that they are yours.
- The Plugin Portal reviews the first version of a plugin only, as a rule, so the release commit and the day can be the same day.
