package dev.framebind.lab.energy

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Instrumentation
import android.app.UiAutomation
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Swaps the test's [UiAutomation] between two kinds. With accessibility on, the test can read the
 * screen, which also turns on the app's accessibility support. A measured window uses
 * [UiAutomation.FLAG_DONT_USE_ACCESSIBILITY], so the app runs as for a user. Switching destroys the
 * old connection, so ask [current] each time.
 */
internal class AutomationSwitch(private val instrumentation: Instrumentation) {

    var current: UiAutomation = instrumentation.uiAutomation
        private set

    fun withAccessibility(): Boolean = switchTo(0)

    fun withoutAccessibility(): Boolean = switchTo(UiAutomation.FLAG_DONT_USE_ACCESSIBILITY)

    /** Every window's root, as a Compose dialog is its own window. */
    fun roots(): List<AccessibilityNodeInfo> {
        val windows = try {
            current.windows
        } catch (_: RuntimeException) {
            emptyList()
        }
        val roots = windows.mapNotNull { it.root }
        return roots.ifEmpty { listOfNotNull(current.rootInActiveWindow) }
    }

    private fun switchTo(flags: Int): Boolean {
        try {
            current = instrumentation.getUiAutomation(flags)
            if (flags == 0) allowWindowListing(current)
            return true
        } catch (_: RuntimeException) {
            // The old connection may be gone.
            return false
        }
    }

    /** Needed for `getWindows()` to list anything. */
    private fun allowWindowListing(automation: UiAutomation) {
        val info = automation.serviceInfo ?: return
        info.flags = info.flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        automation.serviceInfo = info
    }
}
