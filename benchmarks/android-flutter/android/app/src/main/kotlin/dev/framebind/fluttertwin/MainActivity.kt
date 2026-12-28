package dev.framebind.fluttertwin

import android.os.Bundle
import android.view.View
import android.view.WindowManager
import android.view.contentcapture.ContentCaptureManager
import io.flutter.embedding.android.FlutterActivity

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
     * The string extra `open` (`feed`, `sheets`, `transition` or `controls`) starts Dart on that
     * page alone.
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
