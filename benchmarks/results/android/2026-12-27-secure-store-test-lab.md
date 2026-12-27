# The secure store on Android, over a real Keystore: Firebase Test Lab, 2026-12-27

The secure store plugin's Kotlin half (`plugins/secure-store/android`) ran over Android's own Keystore for the first time, through its test app (`src/androidTest`, `StoreLabInstrumentation` with no step named), on two virtual phones and one real one. Every step passed on all three. The working tree of that day, not committed; a debug build.

| | Virtual, API 30 | Virtual, API 36 | Pixel 8 (`shiba`), API 35 |
| --- | --- | --- | --- |
| Steps | 9 of 9 | 9 of 9 | 9 of 9 |
| Who holds the key | software | software | the trusted environment |
| `in_hardware` | refused, `NoHardware` | refused, `NoHardware` | stored and read |
| Put, 32 bytes | 4.5 ms | 4.9 ms | 22.4 ms |
| Get, 32 bytes | 2.6 ms | 3.0 ms | 12.4 ms |
| Put, 16 KiB | 4.9 ms | 5.3 ms | 23.8 ms |
| Get, 16 KiB | 3.4 ms | 9.2 ms | 13.0 ms |

Each time is the median of repeated calls on one device, so it says how large the cost is and no more.

## What the steps show

- A secret is there after a put, and in a second call, so the folder's sync and the lock file work on Android's file system.
- The key's facts are those the half asks for, and the level that `security` says is `KeyInfo`'s.
- The Keystore refuses to encrypt with an IV given to it.
- The files lie under the app's `no_backup` folder.
- A changed byte is `Corrupt`.
- Two processes that make the first put at once end with one key, 20 rounds.

## The system's log

The app's process wrote no name and no value of a secret in any of the three runs, by a look at its lines. On API 30 the system's own `keystore` writes the alias of a key when it is asked for or deleted (`framebind.secure_store.key1`): a fixed name of the plugin's, the same in every app.

## Not shown here

The app stopped and killed, a full disk, a second user, the Keystore's service killed, a new install: `scripts/lab-secure-store.sh` runs those on an emulator. A locked phone, a changed screen lock and an update of the system need a person with a phone.

## Running it again

```sh
gcloud firebase test android run --type instrumentation \
  --app <any debug APK whose minSdk is not above the device's> \
  --test plugins/secure-store/android/build/outputs/apk/androidTest/debug/plugin-secure-store-debug-androidTest.apk \
  --test-runner-class dev.framebind.plugin.securestore.StoreLabInstrumentation \
  --device model=MediumPhone.arm,version=30 --timeout 6m --no-record-video --no-performance-metrics
```

`gcloud` has no `--test-package` any more. The `:lab-energy` app needs API 31, so on API 30 the platform-views twin went beside the test app. Test Lab writes that it is deprecated and ends on 2027-09-30.
