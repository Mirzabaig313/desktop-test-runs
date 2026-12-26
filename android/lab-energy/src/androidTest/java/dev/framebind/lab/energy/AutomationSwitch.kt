package dev.framebind.lab.energy

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Instrumentation
import android.app.UiAutomation
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Holds the test's [UiAutomation] connection and swaps it between two kinds.
 *
 * A connection with accessibility on lets the test read the apps' accessibility trees, and it
 * switches on the accessibility support of the app in front (Flutter builds its semantics tree
 * only while an accessibility service is on). A connection created with
 * [UiAutomation.FLAG_DONT_USE_ACCESSIBILITY] still runs shell commands and injects input, but
 * leaves accessibility off, so a measured window runs the way the app runs for a user.
 * `Instrumentation.getUiAutomation(flags)` destroys the connection with other flags and makes a
 * new one, so everything that keeps a connection asks [current] again at each call.
 */
internal class AutomationSwitch(private val instrumentation: Instrumentation) {

    /** The connection to use now. Starts as the default one, with accessibility on. */
    var current: UiAutomation = instrumentation.uiAutomation
        private set

    /** Switches to the connection that can read accessibility trees. False when it failed. */
    fun withAccessibility(): Boolean = switchTo(0)

    /** Switches to the connection that leaves accessibility off. False when it failed. */
    fun withoutAccessibility(): Boolean = switchTo(UiAutomation.FLAG_DONT_USE_ACCESSIBILITY)

    /**
     * The root of every window on the screen (a Compose dialog is a window of its own), or the
     * active window's root when the windows cannot be listed. Needs the accessibility connection.
     */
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
            // The old connection may be gone; the next call asks the instrumentation again.
            return false
        }
    }

    /** `getWindows()` lists nothing unless the service asks to retrieve interactive windows. */
    private fun allowWindowListing(automation: UiAutomation) {
        val info = automation.serviceInfo ?: return
        info.flags = info.flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        automation.serviceInfo = info
    }
}
