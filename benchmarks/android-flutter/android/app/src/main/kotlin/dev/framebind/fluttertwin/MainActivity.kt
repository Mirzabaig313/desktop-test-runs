package dev.framebind.fluttertwin

import android.os.Bundle
import android.view.View
import android.view.WindowManager
import android.view.contentcapture.ContentCaptureManager
import io.flutter.embedding.android.FlutterActivity

/**
 * Flutter's own activity with the Compose twin's window settings: out of screenshots and
 * recents unless a local test build opts in, no content capture, no view in the autofill
 * structure. Kotlin never logs.
 */
class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!BuildConfig.ALLOW_SCREENSHOTS) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        window.decorView.importantForAutofill =
            View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    }

    /**
     * The intent's string extra `open` with the value `feed`, `sheets`, `transition` or
     * `controls` starts Dart on the route `/feed`, `/sheets`, `/transition` or `/controls` (that
     * page as the only screen); no extra, or any other value, keeps Flutter's own choice (the
     * route `/`, Home). Runs on the main thread.
     */
    override fun getInitialRoute(): String? =
        intent.getStringExtra(EXTRA_OPEN)?.let { PAGE_ROUTES[it] } ?: super.getInitialRoute()

    private companion object {
        const val EXTRA_OPEN = "open"
        val PAGE_ROUTES = mapOf(
            "feed" to "/feed",
            "sheets" to "/sheets",
            "transition" to "/transition",
            "controls" to "/controls",
        )
    }
}
